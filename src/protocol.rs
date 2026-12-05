//! Messages sent by the view's sandboxed HTML frame via `openidea.postMessage`.

use serde_json::Value;

use crate::git::Section;

/// A button or context-menu action. Only the fields the action needs are set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Action {
    pub id: String,
    pub message: String,
    pub section: Option<Section>,
    pub path: Option<String>,
    pub value: Option<String>,
    pub hunk: Option<usize>,
    /// The first line of a block of unchanged lines.
    pub from: Option<usize>,
    /// The line after the last line of a block of unchanged lines.
    pub to: Option<usize>,
    pub lines: Vec<usize>,
    pub line: Option<u32>,
    pub text: Option<String>,
    /// The id the page gave this request, to clear its loading indicator.
    pub request: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// The frame loaded and asks for the state of the view.
    Ready,
    /// The commit message textbox changed.
    Text(String),
    /// A tab was clicked; `key` is `summary`, `wd:<path>` or `staged:<path>`.
    Tab { key: String },
    /// A file name was clicked: open its tab. The triangle sends an `expand`
    /// action instead, which never changes the active tab.
    Select { section: Section, path: String },
    /// A button, hunk control or context-menu item was used.
    ///
    /// Boxed to keep the smaller messages cheap to pass around.
    Action(Box<Action>),
}

impl From<Action> for Message {
    fn from(action: Action) -> Self {
        Message::Action(Box::new(action))
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn number<T: TryFrom<u64>>(value: &Value, key: &str) -> Option<T> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| T::try_from(n).ok())
}

fn lines(value: &Value) -> Vec<usize> {
    value
        .get("lines")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_u64())
                .filter_map(|n| usize::try_from(n).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse(raw: &str) -> Option<Message> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let kind = value.get("t")?.as_str()?;
    match kind {
        "ready" => Some(Message::Ready),
        "msg" => Some(Message::Text(text(&value, "v")?)),
        "tab" => Some(Message::Tab {
            key: text(&value, "key")?,
        }),
        "select" => Some(Message::Select {
            section: Section::from_key(value.get("sec")?.as_str()?)?,
            path: text(&value, "path")?,
        }),
        "act" => Some(Message::Action(Box::new(Action {
            id: text(&value, "id")?,
            message: text(&value, "msg").unwrap_or_default(),
            section: value
                .get("sec")
                .and_then(Value::as_str)
                .and_then(Section::from_key),
            path: text(&value, "path"),
            value: text(&value, "value"),
            hunk: number::<usize>(&value, "hunk"),
            from: number::<usize>(&value, "from"),
            to: number::<usize>(&value, "to"),
            lines: lines(&value),
            line: number::<u32>(&value, "line"),
            text: text(&value, "text"),
            request: text(&value, "request"),
        }))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_message_kind() {
        assert_eq!(
            parse(r#"{"t":"msg","v":"fix bug"}"#),
            Some(Message::Text("fix bug".into()))
        );
        assert_eq!(
            parse(r#"{"t":"tab","key":"summary"}"#),
            Some(Message::Tab {
                key: "summary".into()
            })
        );
        assert_eq!(
            parse(r#"{"t":"select","sec":"staged","path":"src/a.rs"}"#),
            Some(Message::Select {
                section: Section::Staged,
                path: "src/a.rs".into()
            })
        );
        assert_eq!(
            parse(r#"{"t":"act","id":"stage","path":"a.rs","msg":"m"}"#),
            Some(
                Action {
                    id: "stage".into(),
                    path: Some("a.rs".into()),
                    message: "m".into(),
                    ..Action::default()
                }
                .into()
            )
        );
    }

    #[test]
    fn parses_hunk_and_menu_fields() {
        let action = parse(
            r#"{"t":"act","id":"stage-lines","sec":"wd","path":"a.rs","hunk":2,"lines":[1,3],"line":9,"value":"b","text":"x","request":"r7"}"#,
        );
        let Some(Message::Action(action)) = action else {
            panic!("expected an action")
        };
        assert_eq!(action.hunk, Some(2));
        assert_eq!(action.lines, vec![1, 3]);
        assert_eq!(action.section, Some(Section::Working));
        assert_eq!(action.value.as_deref(), Some("b"));
        assert_eq!(action.line, Some(9));
        assert_eq!(action.text.as_deref(), Some("x"));
        assert_eq!(action.request.as_deref(), Some("r7"));
    }

    #[test]
    fn rejects_unknown_or_malformed_messages() {
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"t":"unknown"}"#), None);
        assert_eq!(parse(r#"{"t":"select","sec":"other","path":"a"}"#), None);
        assert_eq!(
            parse(r#"{"t":"act","id":"commit"}"#),
            Some(Message::Action(Box::new(Action {
                id: "commit".into(),
                ..Action::default()
            })))
        );
    }
}
