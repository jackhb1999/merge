//! Git Sentinel — a custom Git commit side bar for OpenIDEA.
//!
//! The view is a themed HTML body that shows the working tree and the index
//! separately, with the selected file's diff and stage / unstage / discard /
//! commit actions. Git state comes from the approved `git` process; the IDE's
//! pending commit draft is read through `vcs.read` as well.

mod git;
mod protocol;
mod ui;

use git::{Entry, Section};
use openidea_plugin::host;
use openidea_plugin::views::{Body, Button, View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Event, Invocation, Plugin, register_plugin};
use protocol::Message;
use ui::RenderInput;

const VIEW: &str = "git-sentinel";

#[derive(Debug)]
struct State {
    message: String,
    selection: Option<(Section, String)>,
    active_tab: String,
    working_open: bool,
    staged_open: bool,
    error: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            message: String::new(),
            selection: None,
            active_tab: "summary".into(),
            working_open: true,
            staged_open: true,
            error: None,
        }
    }
}

#[derive(Default)]
pub struct GitSentinel {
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

impl GitSentinel {
    /// Run one action from the HTML frame. Errors are shown in the view rather
    /// than failing the event, so the user can correct the message or retry.
    fn apply_action(&mut self, id: &str, path: Option<&str>, section: Option<Section>, ctx: &Invocation) -> Result<(), Error> {
        if id == "toggle" {
            if let Some(section) = section {
                match section {
                    Section::Working => self.state.working_open = !self.state.working_open,
                    Section::Staged => self.state.staged_open = !self.state.staged_open,
                }
            }
            return Ok(());
        }

        let project = ctx.project().ok_or_else(|| Error::Failed("Open a project first.".into()))?;

        match id {
            "refresh" => {}
            "stage" => {
                let path = path.ok_or_else(|| Error::Invalid("stage needs a path".into()))?;
                git::stage(&project, &[path.to_owned()])?;
            }
            "unstage" => {
                let path = path.ok_or_else(|| Error::Invalid("unstage needs a path".into()))?;
                git::unstage(&project, &[path.to_owned()])?;
            }
            "discard" => {
                let path = path.ok_or_else(|| Error::Invalid("discard needs a path".into()))?;
                let entries = git::status(&project)?;
                let entry = find_entry(&entries, Section::Working, path)
                    .ok_or_else(|| Error::NotFound(format!("{id}: {path}")))?;
                git::discard(&project, std::slice::from_ref(entry))?;
            }
            "stage-all" => git::stage_all(&project)?,
            "unstage-all" => git::unstage_all(&project)?,
            "discard-all" => {
                let entries = git::status(&project)?;
                let working: Vec<Entry> = entries.into_iter().filter(Entry::working).collect();
                git::discard(&project, &working)?;
            }
            "commit" => git::commit(&project, &self.state.message)?,
            _ => {}
        }
        Ok(())
    }
}

impl Plugin for GitSentinel {
    fn run_command(&mut self, id: &str, _ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "refresh" => {
                host::refresh_view(VIEW);
                Ok(Some("Git Sentinel refreshed.".into()))
            }
            "open" => {
                host::reveal_view(VIEW)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        if events.iter().any(|event| matches!(event, Event::VcsChanged(_))) {
            host::refresh_view(VIEW);
        }
    }
}

impl Views for GitSentinel {
    fn render(&mut self, view: &str, _viewport: Option<Viewport>, ctx: &Invocation) -> Result<View, Error> {
        if view != VIEW {
            return Err(Error::NotFound(format!("view {view}")));
        }
        let Some(project) = ctx.project() else {
            return Ok(View::message("Open a project to see its Git changes."));
        };

        let entries = match git::status(&project) {
            Ok(entries) => entries,
            Err(error) => {
                let message = format!("Git Sentinel cannot read this repository: {error}");
                return Ok(View::new(Body::Message(message)).status("Git is unavailable"));
            }
        };
        let branch = git::branch(&project).unwrap_or_else(|_| "(unknown)".into());

        // `vcs.read`: the commit the IDE is preparing right now. Best effort —
        // it is unavailable outside a window or in an untrusted project.
        let mut included: Vec<String> = Vec::new();
        if let Ok(Some(draft)) = host::pending_commit() {
            if self.state.message.is_empty() {
                self.state.message = draft.message;
            }
            included = draft.changes.into_iter().map(|change| change.path).collect();
        }

        if let Some((section, path)) = &self.state.selection
            && find_entry(&entries, *section, path).is_none()
        {
            self.state.selection = None;
            self.state.active_tab = "summary".into();
        }

        let (working_diff, staged_diff) = match &self.state.selection {
            Some((section, path)) => {
                let diff = |section| match git::diff(&project, path, section) {
                    Ok(diff) => diff,
                    Err(error) => format!("Unable to read the diff: {error}"),
                };
                match section {
                    Section::Working => (diff(Section::Working), String::new()),
                    Section::Staged => (String::new(), diff(Section::Staged)),
                }
            }
            None => (String::new(), String::new()),
        };

        let html = ui::render(&RenderInput {
            branch,
            entries: &entries,
            message: &self.state.message,
            selection: self.state.selection.as_ref().map(|(section, path)| (*section, path.as_str())),
            active_tab: &self.state.active_tab,
            working_open: self.state.working_open,
            staged_open: self.state.staged_open,
            working_diff: &working_diff,
            staged_diff: &staged_diff,
            included_paths: &included,
            error: self.state.error.as_deref(),
        });

        let working = entries.iter().filter(|entry| entry.working()).count();
        let staged = entries.iter().filter(|entry| entry.staged()).count();
        let status = format!("{working} working · {staged} staged · {} in commit", included.len());
        Ok(View::new(Body::Html(html))
            .button(Button::new("refresh", "Refresh").icon("refresh"))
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
                        self.state.active_tab = key.clone();
                        self.state.selection = key.split_once(':').and_then(|(sec, path)| {
                            Section::from_key(sec).map(|section| (section, path.to_owned()))
                        });
                        host::refresh_view(VIEW);
                    }
                    Message::Select { section, path } => {
                        self.state.selection = Some((section, path.clone()));
                        self.state.active_tab = format!("{}:{}", section.key(), path);
                        host::refresh_view(VIEW);
                    }
                    Message::Action { id, path, section, message } => {
                        self.state.message = message;
                        self.state.error = None;
                        if let Err(error) = self.apply_action(&id, path.as_deref(), section, ctx) {
                            self.state.error = Some(error.to_string());
                        }
                        host::refresh_view(VIEW);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

register_plugin!(GitSentinel, views);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::{CommitChange, CommitDraft, ProcessOutput};

    fn install_git_mock() -> MockHost {
        let host = MockHost::install().with_capabilities(&["project.read", "vcs.read", "events", "process:git"]);
        host.on_process("git", |args, _| {
            let output = match args.first().map(String::as_str) {
                Some("status") => " M README.md\0M  lib.rs\0",
                Some("rev-parse") => "master\n",
                Some("diff") => "@@ -1 +1 @@\n-old\n+new\n",
                _ => "",
            };
            Ok(ProcessOutput { status: Some(0), stdout: output.into(), stderr: String::new() })
        });
        host
    }

    fn html_of(view: View) -> String {
        match view.body {
            Body::Html(html) => html,
            other => panic!("expected HTML body, got {other:?}"),
        }
    }

    #[test]
    fn renders_working_and_staged_files_with_draft_message() {
        let host = install_git_mock();
        host.set_commit_draft(Some(CommitDraft {
            revision: 7,
            message: "Add index to readme".into(),
            amend: false,
            changes: vec![CommitChange { path: "lib.rs".into(), ..CommitChange::default() }],
        }));
        let ctx = host.invocation();
        let mut plugin = GitSentinel::default();
        let view = plugin.render(VIEW, None, &ctx).unwrap();
        let html = html_of(view);
        assert!(html.contains("master"));
        assert!(html.contains("Working Directory"));
        assert!(html.contains("Staged Files"));
        assert!(html.contains("README.md"));
        assert!(html.contains("lib.rs"));
        assert!(html.contains("Add index to readme"));
        assert!(html.contains("Commit 1 file"));
    }

    #[test]
    fn typing_does_not_refresh_but_selection_does() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = GitSentinel::default();
        plugin
            .handle(VIEW, ViewEvent::Message(r#"{"t":"msg","v":"a message"}"#.into()), &ctx)
            .unwrap();
        assert!(host.refreshed_views().is_empty());
        assert_eq!(plugin.state.message, "a message");

        plugin
            .handle(
                VIEW,
                ViewEvent::Message(r#"{"t":"select","sec":"wd","path":"README.md"}"#.into()),
                &ctx,
            )
            .unwrap();
        assert_eq!(host.refreshed_views(), vec![VIEW]);
        assert_eq!(plugin.state.selection, Some((Section::Working, "README.md".into())));
    }

    #[test]
    fn stage_and_commit_actions_run_git_and_refresh() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = GitSentinel::default();
        plugin
            .handle(
                VIEW,
                ViewEvent::Message(r#"{"t":"act","id":"stage","path":"README.md","msg":"do it"}"#.into()),
                &ctx,
            )
            .unwrap();
        assert!(host.process_runs().iter().any(|run| run.args.first().map(String::as_str) == Some("add")));
        assert_eq!(plugin.state.message, "do it");

        plugin
            .handle(VIEW, ViewEvent::Message(r#"{"t":"act","id":"commit","msg":"do it"}"#.into()), &ctx)
            .unwrap();
        assert!(host.process_runs().iter().any(|run| run.args.first().map(String::as_str) == Some("commit")));
        assert_eq!(host.refreshed_views().len(), 2);
    }

    #[test]
    fn commands_reveal_and_refresh_the_view() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = GitSentinel::default();
        plugin.run_command("open", &ctx, None).unwrap();
        assert_eq!(host.revealed_views(), vec![VIEW]);
        plugin.run_command("refresh", &ctx, None).unwrap();
        assert_eq!(host.refreshed_views(), vec![VIEW]);
    }

    #[test]
    fn a_vcs_change_refreshes_the_view() {
        let host = install_git_mock();
        let ctx = host.invocation();
        GitSentinel::default().handle_events(&[Event::VcsChanged("/project".into())], &ctx);
        assert_eq!(host.refreshed_views(), vec![VIEW]);
    }
}
