//! The document of the view: the styles, the markup and the script.
//!
//! The three files live in `web/` and are inlined at compile time: the
//! plugin runs in a sandbox without a file system, so its resources have to
//! be in the binary. Keeping them in files of their own gives them syntax
//! highlighting and linting, and a build step could minify them later
//! without the Rust side changing.

use crate::highlight::escape_html as esc;
use crate::i18n::Strings;

/// The styles of the view.
const STYLES: &str = include_str!("../../web/styles.css");
/// The script of the view.
const APP: &str = include_str!("../../web/app.js");
/// The markup of the view. Every changing part is an empty region.
const BODY: &str = include_str!("../../web/shell.html");

/// The document of the view.
///
/// It is the same for every state of the repository: the IDE gives a plugin
/// frame the key of its document, so a changed document reloads the frame and
/// the view flashes. The parts that change are sent to the page as messages
/// instead, and the page asks for the state when it is ready.
///
/// The document names the project it shows. The messages of the IDE go to
/// every window, so the page has to know which ones belong to it; the name is
/// the only thing that changes when another project is opened, and then the
/// frame is reloaded, which is right: the content is another one.
pub fn shell(strings: &Strings, project: &str) -> String {
    let body = BODY
        .replace("{{switch_repository}}", &esc(strings.switch_repository))
        .replace("{{branches}}", &esc(strings.branches))
        .replace("{{remote_branch}}", &esc(strings.remote_branch))
        .replace("{{pull}}", &esc(strings.pull))
        .replace("{{push}}", &esc(strings.push))
        .replace("{{commit_message}}", &esc(strings.commit_message))
        .replace("{{ai_commit}}", &esc(strings.ai_commit))
        .replace("{{loading}}", &esc(strings.loading));
    let mut out = String::with_capacity(STYLES.len() + APP.len() + body.len() + 128);
    out.push_str("<!doctype html><html><head><meta charset=\"utf-8\"><style>");
    out.push_str(STYLES);
    out.push_str("</style></head><body data-project=\"");
    out.push_str(&esc(project));
    out.push_str("\">");
    out.push_str(&body);
    out.push_str("<script>");
    out.push_str(APP);
    out.push_str("</script></body></html>");
    out
}
