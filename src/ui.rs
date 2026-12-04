//! The Merge commit side bar, rendered into a sandboxed HTML view body.
//!
//! Purely visual state (branch menu, group collapse, line selection, context
//! folding, word wrap) is handled by the page itself. Inline diffs arrive over
//! `openidea.onMessage`, so opening a file never reloads the frame.

use crate::git::{DiffKind, DiffLine, Entry, Hunk, Patch, Section};
use crate::highlight::{escape_html as esc, highlight};
use crate::i18n::Strings;

/// A file whose inline diff is currently expanded.
pub struct FileDiff<'a> {
    pub section: Section,
    pub path: &'a str,
    pub patch: &'a Patch,
}

/// Options needed to render a single file's diff, also used for incremental
/// updates sent with `host::post_view_message`.
pub struct DiffOptions<'a> {
    pub strings: &'a Strings,
    pub word_wrap: bool,
}

pub struct RenderInput<'a> {
    pub strings: &'a Strings,
    pub branch: &'a str,
    pub branches: &'a [String],
    pub author: &'a str,
    pub entries: &'a [Entry],
    pub message: &'a str,
    pub active_tab: &'a str,
    /// A file tab, when one is active: only that file's content is rendered.
    pub active_file: Option<(Section, String)>,
    pub expanded: &'a [(Section, String)],
    pub file_diffs: &'a [FileDiff<'a>],
    pub hide_whitespace: bool,
    pub word_wrap: bool,
    pub included_paths: &'a [String],
    pub commands: &'a [String],
    pub error: Option<&'a str>,
    pub info: Option<&'a str>,
}

const HEAD: &str = r#"<!doctype html><html><head><meta charset="utf-8"><style>
*{box-sizing:border-box}
[hidden]{display:none!important}
body{margin:0;font-family:var(--openidea-font-ui,system-ui,sans-serif);font-size:var(--openidea-font-size,13px);color:var(--openidea-fg,#333);background:transparent}
button{font:inherit;color:var(--openidea-fg,#333);background:var(--openidea-bg-elevated,transparent);border:1px solid var(--openidea-border,#bbb);border-radius:4px;padding:3px 9px;cursor:pointer;white-space:nowrap}
button:hover:not(:disabled){background:var(--openidea-bg-hover,rgba(128,128,128,.15))}
button:disabled{opacity:.45;cursor:default}
.hdr{display:flex;align-items:center;gap:8px;padding:7px 10px;border-bottom:1px solid var(--openidea-border,#ccc)}
.branch-box{position:relative}
.branch{display:inline-flex;align-items:center;gap:6px;padding:3px 10px;border:1px solid var(--openidea-border,#ccc);border-radius:4px;color:var(--openidea-fg-strong,#222)}
.branch-menu{position:absolute;top:100%;left:0;z-index:20;min-width:170px;max-height:240px;overflow:auto;padding:4px;border:1px solid var(--openidea-border,#bbb);border-radius:5px;background:var(--openidea-bg-elevated,#fff);box-shadow:0 6px 18px rgba(0,0,0,.2)}
.branch-menu button{display:block;width:100%;text-align:left;border:none;background:transparent;padding:5px 8px}
.branch-menu button:hover{background:var(--openidea-bg-hover,rgba(128,128,128,.15))}
.branch-menu .cur{font-weight:700;color:var(--openidea-accent,#3574f0)}
.spacer{flex:1}
.bgroup{display:inline-flex;border:1px solid var(--openidea-border,#bbb);border-radius:4px;overflow:hidden}
.bgroup button{border:none;border-radius:0}
.tabs{display:flex;gap:2px;overflow-x:auto;border-bottom:1px solid var(--openidea-border,#ccc);padding:3px 6px 0}
.tab{border:1px solid transparent;border-bottom:none;border-radius:4px 4px 0 0;padding:5px 10px;cursor:pointer;color:var(--openidea-fg-muted,#666);white-space:nowrap;display:flex;align-items:center;gap:5px}
.tab:hover{background:var(--openidea-bg-hover,rgba(128,128,128,.1))}
.tab.active{background:var(--openidea-bg-selected,rgba(128,128,128,.22));color:var(--openidea-fg-strong,#111)}
.badge{display:inline-flex;align-items:center;justify-content:center;width:19px;height:19px;flex:none;border-radius:3px;font-size:11px;font-weight:700;color:var(--openidea-fg-on-accent,#fff);background:var(--openidea-warning,#e0a800)}
.badge-s{background:var(--openidea-success,#2e7d32)}
.badge-d{background:var(--openidea-danger,#c62828)}
.composer{padding:9px 10px;border-bottom:1px solid var(--openidea-border,#ccc)}
.composer-head{display:flex;align-items:baseline;gap:10px;color:var(--openidea-fg-muted,#777);font-size:11px}
textarea{width:100%;min-height:42px;resize:vertical;font:inherit;padding:6px 8px;margin-top:4px;color:var(--openidea-fg,#333);background:var(--openidea-bg-input,rgba(255,255,255,.7));border:1px solid var(--openidea-border,#bbb);border-radius:4px}
textarea:focus{outline:1px solid var(--openidea-focus-ring,#4a90e2)}
.composer-foot{display:flex;align-items:center;gap:10px;margin-top:6px}
.meta{color:var(--openidea-fg-muted,#777);font-size:11px}
.primary{background:var(--openidea-accent,#3574f0);color:var(--openidea-fg-on-accent,#fff);border-color:transparent;padding:5px 14px}
.error,.info{margin-top:6px;padding:5px 8px;border-radius:4px;font-size:11px}
.error{color:var(--openidea-danger,#c62828);background:color-mix(in srgb,var(--openidea-danger,#c62828) 10%,transparent)}
.info{color:var(--openidea-success,#2e7d32);background:color-mix(in srgb,var(--openidea-success,#2e7d32) 10%,transparent)}
.summary{padding:8px 12px;border-bottom:1px solid var(--openidea-border,#ccc);line-height:1.6}
.summary ul{margin:4px 0 0;padding-left:18px;color:var(--openidea-fg-muted,#666)}
.grp{border-bottom:1px solid var(--openidea-border,#ccc)}
.grp-head{display:flex;align-items:center;gap:7px;padding:7px 10px}
.disclose{border:none;background:transparent;padding:0 3px;font-size:11px;cursor:pointer}
.grp-title{font-weight:600;color:var(--openidea-fg-strong,#222)}
.count{color:var(--openidea-fg-muted,#777);font-size:11px}
.row{display:flex;align-items:center;gap:8px;padding:5px 10px 5px 22px;cursor:pointer}
.row:hover{background:var(--openidea-bg-hover,rgba(128,128,128,.1))}
.row.expanded{background:var(--openidea-bg-selected,rgba(128,128,128,.22))}
.path{flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.old{color:var(--openidea-fg-muted,#777);font-size:11px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:35%}
.row button{font-size:11px;padding:2px 8px}
.hunk{margin:0 10px 10px 22px;border:1px solid var(--openidea-border,#ccc);border-radius:4px;overflow:hidden}
.hunkbar{display:flex;align-items:center;gap:6px;padding:3px 6px;background:var(--openidea-bg-hover,rgba(128,128,128,.13));border-bottom:1px solid var(--openidea-border,#ccc)}
.hunkbar .hn{color:var(--openidea-fg-muted,#777);font-family:var(--openidea-font-mono,monospace);font-size:11px}
.hunkbar button{font-size:11px;padding:2px 8px}
.diff{font-family:var(--openidea-font-mono,monospace);font-size:12px;overflow-x:auto}
.diff.wrap .tx{white-space:pre-wrap;word-break:break-all}
.dl{display:flex;min-width:max-content;line-height:1.45;cursor:pointer}
.dl:hover{outline:1px solid var(--openidea-focus-ring,#4a90e2);outline-offset:-1px}
.dl.selected{background:var(--openidea-bg-selected,rgba(128,128,128,.35))}
.dl .ln{display:inline-block;width:40px;flex:none;text-align:right;padding-right:7px;color:var(--openidea-fg-muted,#888);user-select:none}
.dl .mk{display:inline-block;width:14px;flex:none;user-select:none}
.dl .tx{white-space:pre;padding-right:12px}
.dl.add{background:rgba(46,125,50,.12);background:color-mix(in srgb,var(--openidea-success,#2e7d32) 16%,transparent)}
.dl.remove{background:rgba(198,40,40,.12);background:color-mix(in srgb,var(--openidea-danger,#c62828) 16%,transparent)}
.dl.meta{color:var(--openidea-fg-muted,#777)}
.collapsed{padding:2px 0 2px 94px;color:var(--openidea-link,#3574f0);cursor:pointer;background:var(--openidea-bg-hover,rgba(128,128,128,.08))}
.empty{padding:8px;color:var(--openidea-fg-muted,#777)}
.tok-k{color:var(--openidea-link,#7b3fe4);font-weight:600}
.tok-s{color:var(--openidea-success,#2e7d32)}
.tok-c{color:var(--openidea-fg-muted,#888);font-style:italic}
.tok-n{color:var(--openidea-warning,#b8860b)}
.tok-f{color:var(--openidea-accent,#3574f0)}
.tok-t{color:var(--openidea-info,#00838f)}
.ctx{position:fixed;z-index:50;min-width:220px;padding:4px;border:1px solid var(--openidea-border,#bbb);border-radius:5px;background:var(--openidea-bg-elevated,#fff);box-shadow:0 8px 22px rgba(0,0,0,.25)}
.mi{display:flex;align-items:center;justify-content:space-between;gap:18px;padding:5px 9px;cursor:pointer;white-space:nowrap}
.mi:hover{background:var(--openidea-bg-hover,rgba(128,128,128,.15))}
.mi span{color:var(--openidea-fg-muted,#888);font-size:11px}
.sep{height:1px;margin:4px 0;background:var(--openidea-border,#ddd)}
.cmdlog{padding:7px 10px;border-top:1px solid var(--openidea-border,#ccc);color:var(--openidea-fg-muted,#777);font-size:11px}
.cmdlog code{display:block;font-family:var(--openidea-font-mono,monospace);white-space:pre-wrap;word-break:break-all}
</style></head><body>"#;

const SCRIPT: &str = r#"<script>
(function(){
  var msg=document.getElementById('msg');
  var menu=document.getElementById('ctx');
  var ctxTarget=null;
  function send(o){ if(window.openidea && typeof openidea.postMessage==='function'){ openidea.postMessage(JSON.stringify(o)); } }
  function hideMenu(){ if(menu){ menu.hidden=true; } }
  function selectedLines(hunk){ return Array.from(hunk.querySelectorAll('.dl.selected')).map(function(el){ return Number(el.getAttribute('data-line')); }); }
  function fileInfo(el){ var f=el.closest('[data-file-sec]'); return f?{path:f.getAttribute('data-file-path'),sec:f.getAttribute('data-file-sec')}:{path:null,sec:null}; }
  function handleMenu(id){
    if(id==='select-all'){
      if(ctxTarget){ ctxTarget.closest('.hunk').querySelectorAll('.dl').forEach(function(el){ el.classList.add('selected'); }); }
      return;
    }
    if(id==='word-wrap'){
      document.querySelectorAll('.diff').forEach(function(el){ el.classList.toggle('wrap'); });
      send({t:'act',id:'word-wrap',msg:msg?msg.value:''});
      return;
    }
    var d={t:'act',id:id,msg:msg?msg.value:''};
    if(ctxTarget){
      var info=fileInfo(ctxTarget); d.path=info.path; d.sec=info.sec;
      d.line=Number(ctxTarget.getAttribute('data-line-no')||0);
      d.text=ctxTarget.querySelector('.tx')?ctxTarget.querySelector('.tx').textContent:'';
    }
    send(d);
  }
  document.addEventListener('click',function(e){
    var br=e.target.closest('[data-branches]');
    if(br){ var bm=document.getElementById('branch-menu'); if(bm){ bm.hidden=!bm.hidden; } return; }
    var mi=e.target.closest('[data-menu]');
    if(mi){ handleMenu(mi.getAttribute('data-menu')); hideMenu(); return; }
    var b=e.target.closest('[data-act]');
    if(b){
      var d={t:'act',id:b.getAttribute('data-act'),msg:msg?msg.value:''};
      ['path','sec','value','hunk','line','text'].forEach(function(k){
        var v=b.getAttribute('data-'+k);
        if(v!==null){ d[k]=(k==='hunk'||k==='line')?Number(v):v; }
      });
      if(d.id==='stage-lines'){
        var h=b.closest('.hunk'); d.lines=selectedLines(h);
        if(d.lines.length===0){ return; }
      }
      if(d.id==='copy-hunk'){
        var h=b.closest('.hunk');
        d.id='copy';
        d.text=Array.from(h.querySelectorAll('.dl .tx')).map(function(el){ return el.textContent; }).join('\n');
      }
      send(d); hideMenu(); return;
    }
    var ec=e.target.closest('[data-expand-ctx]');
    if(ec){ var block=ec.nextElementSibling; if(block){ block.hidden=!block.hidden; } return; }
    var row=e.target.closest('[data-select]');
    if(row){ send({t:'select',sec:row.getAttribute('data-sec'),path:row.getAttribute('data-path')}); return; }
    var tab=e.target.closest('[data-tab]');
    if(tab){ send({t:'tab',key:tab.getAttribute('data-tab')}); return; }
    var dl=e.target.closest('.dl');
    if(dl){ dl.classList.toggle('selected'); hideMenu(); return; }
    hideMenu();
  });
  document.addEventListener('contextmenu',function(e){
    var dl=e.target.closest('.dl'); if(!dl) return;
    e.preventDefault(); ctxTarget=dl;
    menu.style.left=Math.min(e.clientX,window.innerWidth-235)+'px';
    menu.style.top=Math.min(e.clientY,window.innerHeight-175)+'px';
    menu.hidden=false;
  });
  document.addEventListener('keydown',function(e){
    if(e.target && e.target.tagName==='TEXTAREA') return;
    if(e.key==='Escape'){ hideMenu(); return; }
    if(!e.ctrlKey) return;
    if(e.key==='Enter'){ if(ctxTarget){ handleMenu('open-in-editor'); e.preventDefault(); } }
    else if(e.key.toLowerCase()==='a'){ if(ctxTarget){ handleMenu('select-all'); e.preventDefault(); } }
    else if(e.key.toLowerCase()==='c'){ if(ctxTarget){ handleMenu('copy'); e.preventDefault(); } }
  });
  if(msg){ msg.addEventListener('input',function(){ send({t:'msg',v:this.value}); }); }
  function findFile(sec,path){
    var files=document.querySelectorAll('.file');
    for(var i=0;i<files.length;i++){
      if(files[i].getAttribute('data-file-sec')===sec && files[i].getAttribute('data-file-path')===path){ return files[i]; }
    }
    return null;
  }
  function setInline(f,open,html){
    var box=f.querySelector('.inline'); if(!box) return;
    box.innerHTML=open?html:'';
    box.hidden=!open;
    var tri=f.querySelector('[data-act="expand"]'); if(tri){ tri.textContent=open?'▾':'▸'; }
    var row=f.querySelector('.row'); if(row){ row.classList.toggle('expanded',!!open); }
  }
  if(window.openidea && typeof openidea.onMessage==='function'){
    openidea.onMessage(function(text){
      var d; try{ d=JSON.parse(text); }catch(err){ return; }
      if(d.t==='inline'){
        var f=findFile(d.sec,d.path);
        if(f){ setInline(f,d.open,d.html); }
        return;
      }
      if(d.t==='inline-all'){
        (d.files||[]).forEach(function(item){
          var f=findFile(d.sec,item.path);
          if(f){ setInline(f,d.open,item.html||''); }
        });
        var tri=document.querySelector('[data-group-tri="'+d.sec+'"]');
        if(tri){ tri.textContent=d.open?'▾':'▸'; }
      }
    });
  }
})();
</script></body></html>"#;

fn render_line(
    out: &mut String,
    hunk_index: usize,
    line_index: usize,
    line: &DiffLine,
    path: &str,
) {
    let class = match line.kind {
        DiffKind::Add => "add",
        DiffKind::Remove => "remove",
        DiffKind::Context => "context",
        DiffKind::Meta => "meta",
    };
    let old = line.old_no.map(|n| n.to_string()).unwrap_or_default();
    let new = line.new_no.map(|n| n.to_string()).unwrap_or_default();
    let line_no = line.new_no.or(line.old_no).unwrap_or(0);
    let content = esc(&line.content);
    let marked = highlight(&line.content, path);
    out.push_str(&format!(
        r#"<div class="dl {class}" data-line="{line_index}" data-hunk="{hunk_index}" data-line-no="{line_no}" data-content="{content}"><span class="ln">{old}</span><span class="ln">{new}</span><span class="mk">{mark}</span><span class="tx">{marked}</span></div>"#,
        mark = esc(&line.mark.to_string())
    ));
}

fn render_hunk(
    options: &DiffOptions<'_>,
    file: &FileDiff<'_>,
    hunk_index: usize,
    hunk: &Hunk,
) -> String {
    let s = options.strings;
    let key = file.section.key();
    let path = esc(file.path);
    let mut out = String::from(r#"<div class="hunk">"#);

    // Only the two line numbers: no `diff --git` / `@@` headers are shown.
    out.push_str(r#"<div class="hunkbar">"#);
    out.push_str(&format!(
        r#"<button class="disclose" data-act="copy-hunk" title="{copy}">⧉</button><span class="hn">{old} {new}</span><span class="spacer"></span>"#,
        copy = esc(s.copy),
        old = hunk.old_start,
        new = hunk.new_start
    ));
    let common = format!(r#"data-sec="{key}" data-path="{path}" data-hunk="{hunk_index}""#);
    if file.section == Section::Working {
        out.push_str(&format!(
            r#"<button {common} data-act="stage-lines">{stage_selected}</button>"#,
            stage_selected = esc(s.stage_selected)
        ));
        out.push_str(&format!(
            r#"<button {common} data-act="discard-hunk">{discard_hunk}</button>"#,
            discard_hunk = esc(s.discard_hunk)
        ));
        out.push_str(&format!(
            r#"<button {common} data-act="stage-hunk">{stage_hunk}</button>"#,
            stage_hunk = esc(s.stage_hunk)
        ));
    } else {
        out.push_str(&format!(
            r#"<button {common} data-act="unstage-hunk">{unstage_hunk}</button>"#,
            unstage_hunk = esc(s.unstage_hunk)
        ));
    }
    out.push_str("</div>");

    out.push_str(&format!(
        r#"<div class="diff{wrap}">"#,
        wrap = if options.word_wrap { " wrap" } else { "" }
    ));
    if hunk.lines.is_empty() {
        out.push_str(&format!(
            r#"<div class="empty">{}</div>"#,
            esc(s.no_changes)
        ));
    }
    // Collapse runs of unchanged lines by default.
    let mut index = 0;
    while index < hunk.lines.len() {
        if hunk.lines[index].kind != DiffKind::Context {
            render_line(&mut out, hunk_index, index, &hunk.lines[index], file.path);
            index += 1;
            continue;
        }
        let start = index;
        while index < hunk.lines.len() && hunk.lines[index].kind == DiffKind::Context {
            index += 1;
        }
        let run = &hunk.lines[start..index];
        if run.len() > 3 {
            out.push_str(&format!(
                r#"<div class="collapsed" data-expand-ctx>⋯ {} {}</div><div class="ctx" hidden>"#,
                run.len(),
                esc(s.unchanged_lines)
            ));
            for (offset, line) in run.iter().enumerate() {
                render_line(&mut out, hunk_index, start + offset, line, file.path);
            }
            out.push_str("</div>");
        } else {
            for (offset, line) in run.iter().enumerate() {
                render_line(&mut out, hunk_index, start + offset, line, file.path);
            }
        }
    }
    out.push_str("</div></div>");
    out
}

/// Render just the inline diff of one file, for incremental frame updates.
pub fn render_inline_diff(options: &DiffOptions<'_>, file: &FileDiff<'_>) -> String {
    if file.patch.hunks.is_empty() {
        return format!(
            r#"<div class="hunk"><div class="empty">{}</div></div>"#,
            esc(options.strings.no_changes)
        );
    }
    let mut out = String::new();
    for (index, hunk) in file.patch.hunks.iter().enumerate() {
        out.push_str(&render_hunk(options, file, index, hunk));
    }
    out
}

/// The badge letter and modifier class. A deleted file always shows a red D.
fn badge_for(entry: &Entry, section: Section) -> (&'static str, &'static str) {
    if entry.deleted() {
        ("D", " badge-d")
    } else if section == Section::Staged {
        (section.badge(), " badge-s")
    } else {
        (section.badge(), "")
    }
}

fn render_tabs(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let mut out = String::from(r#"<div class="tabs">"#);
    out.push_str(&format!(
        r#"<div class="tab{active}" data-tab="summary">{summary}</div>"#,
        active = if input.active_tab == "summary" {
            " active"
        } else {
            ""
        },
        summary = esc(s.summary)
    ));
    for entry in input.entries {
        for section in [Section::Working, Section::Staged] {
            let belongs = match section {
                Section::Working => entry.working(),
                Section::Staged => entry.staged(),
            };
            if !belongs {
                continue;
            }
            let key = format!("{}:{}", section.key(), entry.path);
            let name = entry.path.rsplit(['/', '\\']).next().unwrap_or(&entry.path);
            let (mark, badge) = badge_for(entry, section);
            out.push_str(&format!(
                r#"<div class="tab{active}" data-tab="{key}"><span class="badge{badge}">{mark}</span>{name}</div>"#,
                active = if input.active_tab == key { " active" } else { "" },
                key = esc(&key),
                name = esc(name)
            ));
        }
    }
    out.push_str("</div>");
    out
}

fn render_summary(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let working = input.entries.iter().filter(|e| e.working()).count();
    let staged = input.entries.iter().filter(|e| e.staged()).count();
    let mut out = String::from(r#"<div class="summary">"#);
    out.push_str(&format!(
        "{} <b>{}</b> &middot; {} <b>{}</b> &middot; {} <b>{}</b>",
        esc(s.working_directory),
        working,
        esc(s.staged_files),
        staged,
        esc(s.included_in_commit),
        input.included_paths.len()
    ));
    if !input.included_paths.is_empty() {
        out.push_str("<ul>");
        for path in input.included_paths {
            out.push_str(&format!("<li>{}</li>", esc(path)));
        }
        out.push_str("</ul>");
    }
    out.push_str("</div>");
    out
}

fn entries_in<'a>(input: &RenderInput<'a>, section: Section) -> Vec<&'a Entry> {
    input
        .entries
        .iter()
        .filter(|entry| match section {
            Section::Working => entry.working(),
            Section::Staged => entry.staged(),
        })
        .collect()
}

fn is_expanded(input: &RenderInput<'_>, section: Section, path: &str) -> bool {
    input
        .expanded
        .iter()
        .any(|(sec, p)| *sec == section && p == path)
}

/// One file row. `show_triangle` is false on a file tab, where the file is
/// already open and there is nothing to expand.
fn render_file_row(
    input: &RenderInput<'_>,
    entry: &Entry,
    section: Section,
    expanded: bool,
    show_triangle: bool,
) -> String {
    let s = input.strings;
    let key = section.key();
    let path = esc(&entry.path);
    let (mark, badge) = badge_for(entry, section);
    let mut out = format!(
        r#"<div class="row{active}">"#,
        active = if expanded { " expanded" } else { "" }
    );
    if show_triangle {
        out.push_str(&format!(
            r#"<button class="disclose" data-act="expand" data-sec="{key}" data-path="{path}">{arrow}</button>"#,
            arrow = if expanded { "▾" } else { "▸" }
        ));
    }
    out.push_str(&format!(
        r#"<span class="badge{badge}">{mark}</span><span class="path" data-select="1" data-sec="{key}" data-path="{path}" title="{path}">{path}</span>"#
    ));
    if let Some(old) = &entry.old_path {
        out.push_str(&format!(r#"<span class="old">{} →</span>"#, esc(old)));
    }
    match section {
        Section::Working => {
            out.push_str(&format!(
                r#"<button data-act="discard" data-path="{path}">{}</button>"#,
                esc(s.discard)
            ));
            out.push_str(&format!(
                r#"<button data-act="stage" data-path="{path}">{}</button>"#,
                esc(s.stage)
            ));
        }
        Section::Staged => {
            out.push_str(&format!(
                r#"<button data-act="unstage" data-path="{path}">{}</button>"#,
                esc(s.unstage)
            ));
        }
    }
    out.push_str("</div>");
    out
}

fn render_group(input: &RenderInput<'_>, section: Section) -> String {
    let s = input.strings;
    let options = DiffOptions {
        strings: s,
        word_wrap: input.word_wrap,
    };
    let items = entries_in(input, section);
    let key = section.key();
    let title = if section == Section::Working {
        s.working_directory
    } else {
        s.staged_files
    };
    // The group triangle expands / collapses every file's inline diff.
    let all_expanded = !items.is_empty()
        && items
            .iter()
            .all(|entry| is_expanded(input, section, &entry.path));

    let mut out = String::from(r#"<section class="grp"><div class="grp-head">"#);
    out.push_str(&format!(
        r#"<button class="disclose" data-act="toggle-all" data-sec="{key}" data-group-tri="{key}" title="{hint}">{arrow}</button><span class="grp-title">{title}</span><span class="count">{count}</span><span class="spacer"></span>"#,
        hint = esc(s.toggle_all),
        arrow = if all_expanded { "▾" } else { "▸" },
        title = esc(title),
        count = items.len()
    ));
    match section {
        Section::Working => {
            out.push_str(&format!(
                r#"<button data-act="discard-all">{}</button>"#,
                esc(s.discard_all)
            ));
            out.push_str(&format!(
                r#"<button data-act="stage-all">{}</button>"#,
                esc(s.stage_all)
            ));
        }
        Section::Staged => {
            out.push_str(&format!(
                r#"<button data-act="unstage-all">{}</button>"#,
                esc(s.unstage_all)
            ));
        }
    }
    out.push_str(r#"</div><div class="grp-body">"#);

    for entry in &items {
        let path = esc(&entry.path);
        let expanded = is_expanded(input, section, &entry.path);
        out.push_str(&format!(
            r#"<div class="file" data-file-sec="{key}" data-file-path="{path}">"#
        ));
        out.push_str(&render_file_row(input, entry, section, expanded, true));
        let inline = input
            .file_diffs
            .iter()
            .find(|d| d.section == section && d.path == entry.path)
            .map(|d| render_inline_diff(&options, d))
            .unwrap_or_default();
        out.push_str(&format!(
            r#"<div class="inline"{hidden}>{inline}</div></div>"#,
            hidden = if expanded { "" } else { " hidden" }
        ));
    }
    out.push_str("</div></section>");
    out
}

/// A file tab shows only that file: its row and its diff. No Summary, no
/// Working Directory / Staged Files lists.
fn render_file_tab(input: &RenderInput<'_>, section: Section, path: &str) -> String {
    let s = input.strings;
    let options = DiffOptions {
        strings: s,
        word_wrap: input.word_wrap,
    };
    let mut out = String::new();
    let Some(entry) = input.entries.iter().find(|e| e.path == path) else {
        return format!(r#"<div class="empty">{}</div>"#, esc(s.no_changes));
    };
    out.push_str(&format!(
        r#"<div class="file" data-file-sec="{key}" data-file-path="{path}">"#,
        key = section.key(),
        path = esc(path)
    ));
    out.push_str(&render_file_row(input, entry, section, true, false));
    let inline = input
        .file_diffs
        .iter()
        .find(|d| d.section == section && d.path == path)
        .map(|d| render_inline_diff(&options, d))
        .unwrap_or_else(|| {
            format!(
                r#"<div class="hunk"><div class="empty">{}</div></div>"#,
                esc(s.no_changes)
            )
        });
    out.push_str(&format!(r#"<div class="inline">{inline}</div></div>"#));
    out
}

fn render_menu(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let check = |on: bool| if on { "✓" } else { "" };
    format!(
        concat!(
            r#"<div id="ctx" class="ctx" hidden>"#,
            r#"<div class="mi" data-menu="open-in-editor">{open}<span>Ctrl+Enter</span></div>"#,
            r#"<div class="mi" data-menu="copy">{copy}<span>Ctrl+C</span></div>"#,
            r#"<div class="mi" data-menu="select-all">{all}<span>Ctrl+A</span></div>"#,
            r#"<div class="sep"></div>"#,
            r#"<div class="mi" data-menu="hide-whitespace">{ws}<span>{ws_check}</span></div>"#,
            r#"<div class="mi" data-menu="word-wrap">{wrap}<span>{wrap_check}</span></div>"#,
            "</div>"
        ),
        open = esc(s.open_in_editor),
        copy = esc(s.copy),
        all = esc(s.select_all),
        ws = esc(s.hide_whitespace),
        ws_check = check(input.hide_whitespace),
        wrap = esc(s.word_wrap),
        wrap_check = check(input.word_wrap)
    )
}

pub fn render(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let staged = input.entries.iter().filter(|e| e.staged()).count();
    let column = input.message.lines().last().unwrap_or("").chars().count() + 1;
    let noun = if staged == 1 { s.file } else { s.files };
    let mut out = String::with_capacity(8192);
    out.push_str(HEAD);

    // Header: branch switcher on the left, pull and push on the right.
    out.push_str(r#"<div class="hdr"><div class="branch-box">"#);
    out.push_str(&format!(
        r#"<button class="branch" data-branches title="{title}">⑂ {} ▾</button>"#,
        esc(input.branch),
        title = esc(s.branches)
    ));
    out.push_str(r#"<div id="branch-menu" class="branch-menu" hidden>"#);
    for branch in input.branches {
        out.push_str(&format!(
            r#"<button class="{class}" data-act="switch-branch" data-value="{value}">{}</button>"#,
            esc(branch),
            class = if branch == input.branch { "cur" } else { "" },
            value = esc(branch)
        ));
    }
    out.push_str("</div></div><span class=\"spacer\"></span>");
    out.push_str(&format!(
        r#"<div class="bgroup"><button data-act="pull">↓ {}</button></div>"#,
        esc(s.pull)
    ));
    out.push_str(&format!(
        r#"<div class="bgroup"><button data-act="push">↑ {}</button></div>"#,
        esc(s.push)
    ));
    out.push_str("</div>");

    out.push_str(&render_tabs(input));

    out.push_str(r#"<div class="composer"><div class="composer-head">"#);
    out.push_str(&format!(
        "<span>{}</span><span title=\"{}\">{}</span>",
        esc(s.commit_message),
        esc(s.author),
        esc(input.author)
    ));
    out.push_str("</div>");
    out.push_str(&format!(
        r#"<textarea id="msg" spellcheck="false" placeholder="{}" aria-label="{}">{}</textarea>"#,
        esc(s.commit_message),
        esc(s.commit_message),
        esc(input.message)
    ));
    out.push_str("<div class=\"composer-foot\">");
    out.push_str(&format!(
        "<span class=\"meta\">{line} 1, {column} {col}</span>",
        line = esc(s.line),
        column = column,
        col = esc(s.column)
    ));
    out.push_str(&format!(
        r#"<button class="primary" data-act="commit"{disabled}>{commit} {count} {noun}</button>"#,
        disabled = if staged == 0 { " disabled" } else { "" },
        commit = esc(s.commit),
        count = staged,
        noun = esc(noun)
    ));
    out.push_str("</div>");
    if let Some(error) = input.error {
        out.push_str(&format!(r#"<div class="error">{}</div>"#, esc(error)));
    }
    if let Some(info) = input.info {
        out.push_str(&format!(r#"<div class="info">{}</div>"#, esc(info)));
    }
    out.push_str("</div>");

    match &input.active_file {
        Some((section, path)) => out.push_str(&render_file_tab(input, *section, path)),
        None => {
            if input.active_tab == "summary" {
                out.push_str(&render_summary(input));
            }
            out.push_str(&render_group(input, Section::Working));
            out.push_str(&render_group(input, Section::Staged));
        }
    }
    out.push_str(&render_menu(input));

    if !input.commands.is_empty() {
        out.push_str(r#"<div class="cmdlog">"#);
        out.push_str(&esc(s.git_commands));
        for command in input.commands {
            out.push_str(&format!("<code>{}</code>", esc(command)));
        }
        out.push_str("</div>");
    }
    out.push_str(SCRIPT);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::parse_patch;
    use crate::i18n::strings;

    fn input<'a>(
        strings: &'a Strings,
        entries: &'a [Entry],
        diffs: &'a [FileDiff<'a>],
        branches: &'a [String],
        commands: &'a [String],
    ) -> RenderInput<'a> {
        RenderInput {
            strings,
            branch: "master",
            branches,
            author: "fanjx <f@example.com>",
            entries,
            message: "Add index",
            active_tab: "summary",
            active_file: None,
            expanded: &[],
            file_diffs: diffs,
            hide_whitespace: false,
            word_wrap: false,
            included_paths: &[],
            commands,
            error: None,
            info: None,
        }
    }

    #[test]
    fn renders_branch_controls_badges_and_command_log() {
        let s = strings("en");
        let entries = vec![
            Entry {
                path: "README.md".into(),
                old_path: None,
                index: ' ',
                worktree: 'M',
            },
            Entry {
                path: "lib.rs".into(),
                old_path: None,
                index: 'M',
                worktree: ' ',
            },
        ];
        let diffs: Vec<FileDiff<'_>> = vec![];
        let branches = vec!["main".to_owned(), "master".to_owned()];
        let commands = vec!["git status --porcelain=v1 -z --untracked-files=all".to_owned()];
        let html = render(&input(s, &entries, &diffs, &branches, &commands));
        assert!(html.contains("⑂ master"));
        assert!(html.contains("data-branches"));
        assert!(html.contains("id=\"branch-menu\" class=\"branch-menu\" hidden"));
        assert!(html.contains("data-act=\"pull\""));
        assert!(html.contains("data-act=\"push\""));
        assert!(html.contains(">M<"));
        assert!(html.contains(">S<"));
        assert!(html.contains("Commit 1 file"));
        assert!(html.contains("git status --porcelain=v1"));
        assert!(html.contains("data-act=\"expand\""));
        assert!(html.contains("data-menu=\"hide-whitespace\""));
        assert!(
            !html.contains("diff --git"),
            "no diff --git header in the view"
        );
    }

    #[test]
    fn inline_diff_has_hunk_controls_and_collapsed_context() {
        let s = strings("zh-CN");
        let patch = parse_patch(concat!(
            "diff --git a/a.rs b/a.rs\n",
            "--- a/a.rs\n",
            "+++ b/a.rs\n",
            "@@ -1,7 +1,7 @@\n",
            " c1\n",
            " c2\n",
            " c3\n",
            " c4\n",
            " c5\n",
            "-old\n",
            "+new\n",
        ));
        let entries = vec![Entry {
            path: "a.rs".into(),
            old_path: None,
            index: ' ',
            worktree: 'M',
        }];
        let patches = [patch];
        let expanded = [(Section::Working, "a.rs".to_owned())];
        let diffs = [FileDiff {
            section: Section::Working,
            path: "a.rs",
            patch: &patches[0],
        }];
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let mut data = input(s, &entries, &diffs, &branches, &commands);
        data.expanded = &expanded;
        let html = render(&data);
        assert!(html.contains("data-act=\"stage-hunk\""));
        assert!(html.contains("data-act=\"discard-hunk\""));
        assert!(html.contains("data-act=\"stage-lines\""));
        assert!(html.contains("data-expand-ctx"));
        assert!(html.contains("行未更改"));
        assert!(html.contains("暂存此块"));
        assert!(html.contains("class=\"dl add\""));
        assert!(!html.contains("@@ -1,7"), "hunk header is not displayed");
    }

    #[test]
    fn a_file_tab_shows_only_that_file_not_the_summary_lists() {
        let s = strings("en");
        let patch = parse_patch("@@ -1 +1 @@\n-old\n+new\n");
        let entries = vec![
            Entry {
                path: "a.rs".into(),
                old_path: None,
                index: ' ',
                worktree: 'M',
            },
            Entry {
                path: "b.rs".into(),
                old_path: None,
                index: 'M',
                worktree: ' ',
            },
        ];
        let patches = [patch];
        let diffs = [FileDiff {
            section: Section::Working,
            path: "a.rs",
            patch: &patches[0],
        }];
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let mut data = input(s, &entries, &diffs, &branches, &commands);
        data.active_tab = "wd:a.rs";
        data.active_file = Some((Section::Working, "a.rs".into()));
        let html = render(&data);
        assert!(
            !html.contains("Working Directory"),
            "no summary section on a file tab"
        );
        assert!(
            !html.contains("Staged Files"),
            "no summary section on a file tab"
        );
        assert!(
            !html.contains("data-act=\"toggle-all\""),
            "no group triangle"
        );
        assert!(
            !html.contains("data-file-path=\"b.rs\""),
            "only the active file has a content row"
        );
        assert!(html.contains("data-act=\"stage-hunk\""));
        assert!(html.contains("class=\"dl add\""));
    }

    #[test]
    fn deleted_files_show_a_red_d_badge() {
        let s = strings("en");
        let entries = vec![Entry {
            path: "gone.rs".into(),
            old_path: None,
            index: ' ',
            worktree: 'D',
        }];
        let diffs: Vec<FileDiff<'_>> = vec![];
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let html = render(&input(s, &entries, &diffs, &branches, &commands));
        assert!(html.contains("badge-d\">D<"));
        assert!(html.contains("data-act=\"toggle-all\""));
    }
}
