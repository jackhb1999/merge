//! The Merge commit side bar, rendered into a sandboxed HTML view body.
//!
//! Purely visual state (branch menu, group collapse, line selection, context
//! folding, word wrap) is handled by the page itself. Inline diffs arrive over
//! `openidea.onMessage`, so opening a file never reloads the frame.

use crate::git::{DiffKind, DiffLine, Entry, Hunk, PatchFile, Section};
use crate::highlight::{escape_html as esc, highlight};
use crate::i18n::Strings;

/// A file whose inline diff is currently expanded.
pub struct FileDiff<'a> {
    pub section: Section,
    pub path: &'a str,
    pub file: &'a PatchFile,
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
#cmdlog:empty,#msg-status:empty{display:none}
</style></head><body>"#;

const SCRIPT: &str = r#"<script>
(function(){
  var msg=document.getElementById('msg');
  var menu=document.getElementById('ctx');
  var content=document.getElementById('content');
  var ctxTarget=null;
  var acked=false;
  var mode=null;
  var groups={};
  var pending={};
  function send(o){ if(window.openidea && typeof openidea.postMessage==='function'){ openidea.postMessage(JSON.stringify(o)); } }
  function setHtml(id,html){ var el=document.getElementById(id); if(el && html!==null && html!==undefined){ el.innerHTML=html; } }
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
  // The content region is patched, never rebuilt: the page keeps the scroll
  // position, the selection and the focus, so the view does not flash.
  function resetContent(m){
    if(mode===m){ return; }
    mode=m;
    content.innerHTML='';
    groups={};
    pending={};
  }
  function groupOf(sec){
    var g=groups[sec];
    if(g){ return g; }
    var el=document.createElement('section');
    el.className='grp';
    el.setAttribute('data-grp',sec);
    var head=document.createElement('div');
    head.className='grp-head';
    var body=document.createElement('div');
    body.className='grp-body';
    el.appendChild(head);
    el.appendChild(body);
    content.appendChild(el);
    g={el:el,head:head,body:body,files:{}};
    groups[sec]=g;
    return g;
  }
  function fileOf(sec,path){
    var g=groups[sec];
    if(!g){ return null; }
    var el=g.files[path];
    if(el){ return el; }
    el=document.createElement('div');
    el.className='file';
    el.setAttribute('data-file-sec',sec);
    el.setAttribute('data-file-path',path);
    var row=document.createElement('div');
    row.className='row';
    var box=document.createElement('div');
    box.className='inline';
    box.hidden=true;
    el.appendChild(row);
    el.appendChild(box);
    g.body.appendChild(el);
    g.files[path]=el;
    return el;
  }
  function inlineBox(sec,path){
    var g=groups[sec];
    var el=g && g.files[path];
    return el ? el.querySelector('.inline') : null;
  }
  function setRow(el,html){
    if(el._row===html){ return; }
    var old=el.querySelector('.row');
    if(!old){ return; }
    var tmp=document.createElement('div');
    tmp.innerHTML=html;
    var fresh=tmp.firstElementChild;
    if(fresh){ el.replaceChild(fresh,old); }
    el._row=html;
  }
  function applySummary(html){
    resetContent('summary');
    var el=content.querySelector('.summary');
    if(!el){
      el=document.createElement('div');
      el.className='summary';
      content.insertBefore(el,content.firstChild);
    }
    if(el._html!==html){ el.innerHTML=html; el._html=html; }
  }
  function applyFiles(sec,head,items,last){
    resetContent('summary');
    // A group with many files comes in several messages.
    var p=pending[sec];
    if(!p){ p={head:head,items:[]}; pending[sec]=p; }
    if(head){ p.head=head; }
    var list=items||[];
    for(var i=0;i<list.length;i++){ p.items.push(list[i]); }
    if(!last){ return; }
    pending[sec]=null;
    var g=groupOf(sec);
    if(g.head && g.head._html!==p.head){ g.head.innerHTML=p.head; g.head._html=p.head; }
    var seen={};
    for(var j=0;j<p.items.length;j++){
      var it=p.items[j];
      seen[it.path]=1;
      var el=fileOf(sec,it.path);
      if(!el){ continue; }
      setRow(el,it.row);
      var box=el.querySelector('.inline');
      if(box && !!it.open===box.hidden){ box.hidden=!it.open; }
    }
    var stale=[];
    for(var key in g.files){ if(!seen[key]){ stale.push(key); } }
    for(var k=0;k<stale.length;k++){
      var old=g.files[stale[k]];
      if(old && old.parentNode){ old.parentNode.removeChild(old); }
      delete g.files[stale[k]];
    }
  }
  function applyTab(key,sec,path,row){
    var g=groups[sec];
    var el=g && g.files[path];
    if(mode!=='tab' || !el){
      resetContent('tab');
      el=document.createElement('div');
      el.className='file';
      el.setAttribute('data-file-sec',sec);
      el.setAttribute('data-file-path',path);
      el.innerHTML=row;
      var box=document.createElement('div');
      box.className='inline';
      el.appendChild(box);
      content.appendChild(el);
      groups[sec]={el:null,head:null,body:content,files:{}};
      groups[sec].files[path]=el;
    } else {
      setRow(el,row);
    }
    setActiveTab(key);
  }
  function applyInline(sec,path,open){
    var box=inlineBox(sec,path);
    if(!box){ return; }
    box.innerHTML='';
    box.hidden=!open;
  }
  function applyChunk(sec,path,html){
    var box=inlineBox(sec,path);
    if(!box){ return; }
    box.insertAdjacentHTML('beforeend',html);
  }
  function setActiveTab(key){
    var tabs=document.querySelectorAll('.tab');
    for(var i=0;i<tabs.length;i++){
      tabs[i].classList.toggle('active', tabs[i].getAttribute('data-tab')===key);
    }
  }
  function applyState(d){
    acked=true;
    setHtml('branch-label',d.branch);
    setHtml('branch-menu',d.branch_menu);
    setHtml('ctx',d.ctx);
    setHtml('tabs',d.tabs);
    setHtml('commit-row',d.commit);
    setHtml('cursor',d.cursor);
    setHtml('msg-status',d.status);
    setHtml('cmdlog',d.cmdlog);
    setHtml('composer-author',d.author);
    if(typeof d.message==='string' && msg && msg.value!==d.message && document.activeElement!==msg){ msg.value=d.message; }
    if(d.tab){ setActiveTab(d.tab); }
  }
  if(window.openidea && typeof openidea.onMessage==='function'){
    openidea.onMessage(function(text){
      var d; try{ d=JSON.parse(text); }catch(err){ return; }
      if(d.t==='state'){ applyState(d); return; }
      if(d.t==='summary'){ applySummary(d.html); return; }
      if(d.t==='files'){ applyFiles(d.sec,d.head,d.items||[],d.last!==false); return; }
      if(d.t==='tab'){ applyTab(d.key,d.sec,d.path,d.row); return; }
      if(d.t==='inline'){ applyInline(d.sec,d.path,d.open); return; }
      if(d.t==='chunk'){ applyChunk(d.sec,d.path,d.html); return; }
    });
  }
  // The plugin answers with the whole state. The document is the same every
  // time, so the frame is never reloaded and the view never flashes.
  function requestState(){ if(!acked){ send({t:'ready'}); } }
  requestState();
  setTimeout(requestState,250);
  setTimeout(requestState,1000);
})();
</script></body></html>"#;

/// The markup of one line of a diff.
///
/// The note about a missing final newline is a second element, so a line
/// stays one element and a chunk can end between two lines.
fn render_line(
    strings: &Strings,
    hunk_index: usize,
    line_index: usize,
    line: &DiffLine,
    path: &str,
) -> Vec<String> {
    let class = match line.kind {
        DiffKind::Add => "add",
        DiffKind::Remove => "remove",
        DiffKind::Context => "context",
        DiffKind::Meta => "meta",
    };
    let old = line.old_no.map(|n| n.to_string()).unwrap_or_default();
    let new = line.new_no.map(|n| n.to_string()).unwrap_or_default();
    let line_no = line.new_no.or(line.old_no).unwrap_or(0);
    // The CR of a CRLF file belongs to the content, but it would break the
    // line in the page.
    let text = line.content.strip_suffix('\r').unwrap_or(&line.content);
    let marked = highlight(text, path);
    let mut out = vec![format!(
        r#"<div class="dl {class}" data-line="{line_index}" data-hunk="{hunk_index}" data-line-no="{line_no}"><span class="ln">{old}</span><span class="ln">{new}</span><span class="mk">{mark}</span><span class="tx">{marked}</span></div>"#,
        mark = esc(&line.mark.to_string())
    )];
    if line.no_newline {
        // The file's last line has no newline: git says so below it.
        out.push(format!(
            r#"<div class="dl meta"><span class="ln"></span><span class="ln"></span><span class="mk">\</span><span class="tx">{}</span></div>"#,
            esc(strings.no_newline_at_eof)
        ));
    }
    out
}

/// The markup of one hunk, as a list of elements.
///
/// The elements are kept apart so that a big hunk can be split over several
/// messages: the page appends them in order and gets the same markup.
fn render_hunk(
    options: &DiffOptions<'_>,
    file: &FileDiff<'_>,
    hunk_index: usize,
    hunk: &Hunk,
) -> Vec<String> {
    let s = options.strings;
    let key = file.section.key();
    let path = esc(file.path);
    let mut out: Vec<String> = Vec::new();
    out.push(r#"<div class="hunk">"#.to_owned());

    // Only the two line numbers: no `diff --git` / `@@` headers are shown.
    let mut bar = String::from(r#"<div class="hunkbar">"#);
    bar.push_str(&format!(
        r#"<button class="disclose" data-act="copy-hunk" title="{copy}">⧉</button><span class="hn">{old} {new}</span><span class="spacer"></span>"#,
        copy = esc(s.copy),
        old = hunk.old_start,
        new = hunk.new_start
    ));
    let common = format!(r#"data-sec="{key}" data-path="{path}" data-hunk="{hunk_index}""#);
    if file.section == Section::Working {
        bar.push_str(&format!(
            r#"<button {common} data-act="stage-lines">{stage_selected}</button>"#,
            stage_selected = esc(s.stage_selected)
        ));
        bar.push_str(&format!(
            r#"<button {common} data-act="discard-hunk">{discard_hunk}</button>"#,
            discard_hunk = esc(s.discard_hunk)
        ));
        bar.push_str(&format!(
            r#"<button {common} data-act="stage-hunk">{stage_hunk}</button>"#,
            stage_hunk = esc(s.stage_hunk)
        ));
    } else {
        bar.push_str(&format!(
            r#"<button {common} data-act="unstage-hunk">{unstage_hunk}</button>"#,
            unstage_hunk = esc(s.unstage_hunk)
        ));
    }
    bar.push_str("</div>");
    out.push(bar);
    out.push(format!(
        r#"<div class="diff{wrap}">"#,
        wrap = if options.word_wrap { " wrap" } else { "" }
    ));
    if hunk.lines.is_empty() {
        out.push(format!(r#"<div class="empty">{}</div>"#, esc(s.no_changes)));
    }
    // Collapse runs of unchanged lines by default.
    let mut index = 0;
    while index < hunk.lines.len() {
        if hunk.lines[index].kind != DiffKind::Context {
            out.extend(render_line(
                s,
                hunk_index,
                index,
                &hunk.lines[index],
                file.path,
            ));
            index += 1;
            continue;
        }
        let start = index;
        while index < hunk.lines.len() && hunk.lines[index].kind == DiffKind::Context {
            index += 1;
        }
        let run = &hunk.lines[start..index];
        if run.len() > 3 {
            out.push(format!(
                r#"<div class="collapsed" data-expand-ctx>⋯ {} {}</div>"#,
                run.len(),
                esc(s.unchanged_lines)
            ));
            out.push(r#"<div class="ctx" hidden>"#.to_owned());
            for (offset, line) in run.iter().enumerate() {
                out.extend(render_line(s, hunk_index, start + offset, line, file.path));
            }
            out.push("</div>".to_owned());
        } else {
            for (offset, line) in run.iter().enumerate() {
                out.extend(render_line(s, hunk_index, start + offset, line, file.path));
            }
        }
    }
    out.push("</div>".to_owned());
    out.push("</div>".to_owned());
    out
}

/// Escape text for the HTML body.
pub fn escape(text: &str) -> String {
    esc(text)
}

/// The markup of one file's inline diff, as a list of elements.
///
/// The elements are sent to the page one message at a time, so a diff that
/// does not fit in a single message is split over several.
pub fn render_inline_fragments(options: &DiffOptions<'_>, file: &FileDiff<'_>) -> Vec<String> {
    if file.file.hunks.is_empty() {
        return vec![format!(
            r#"<div class="hunk"><div class="empty">{}</div></div>"#,
            esc(options.strings.no_changes)
        )];
    }
    let mut out = Vec::new();
    for (index, hunk) in file.file.hunks.iter().enumerate() {
        out.extend(render_hunk(options, file, index, hunk));
    }
    out
}

/// Pack the elements into chunks of at most `limit` bytes.
///
/// The page appends the chunks in order, so the result is the same markup as
/// the whole diff. No message is bigger than the limit, which keeps every
/// message below the size the IDE allows.
pub fn pack_chunks(fragments: Vec<String>, limit: usize) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for fragment in fragments {
        if !current.is_empty() && current.len() + fragment.len() > limit {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(&fragment);
    }
    if !current.is_empty() || chunks.is_empty() {
        chunks.push(current);
    }
    chunks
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
    let mut out = String::new();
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

/// The header and the files of one group.
fn render_group(input: &RenderInput<'_>, section: Section) -> Group {
    let s = input.strings;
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

    let mut head = String::from(r#"<div class="grp-head">"#);
    head.push_str(&format!(
        r#"<button class="disclose" data-act="toggle-all" data-sec="{key}" data-group-tri="{key}" title="{hint}">{arrow}</button><span class="grp-title">{title}</span><span class="count">{count}</span><span class="spacer"></span>"#,
        hint = esc(s.toggle_all),
        arrow = if all_expanded { "▾" } else { "▸" },
        title = esc(title),
        count = items.len()
    ));
    match section {
        Section::Working => {
            head.push_str(&format!(
                r#"<button data-act="discard-all">{}</button>"#,
                esc(s.discard_all)
            ));
            head.push_str(&format!(
                r#"<button data-act="stage-all">{}</button>"#,
                esc(s.stage_all)
            ));
        }
        Section::Staged => {
            head.push_str(&format!(
                r#"<button data-act="unstage-all">{}</button>"#,
                esc(s.unstage_all)
            ));
        }
    }
    head.push_str("</div>");

    let files = items
        .iter()
        .map(|entry| {
            let expanded = is_expanded(input, section, &entry.path);
            FileRow {
                path: entry.path.clone(),
                row: render_file_row(input, entry, section, expanded, true),
                open: expanded,
            }
        })
        .collect();
    Group {
        section,
        head,
        files,
    }
}

/// The row of the file a tab shows.
pub fn render_tab_row(input: &RenderInput<'_>, section: Section, path: &str) -> Option<TabFile> {
    let entry = input.entries.iter().find(|e| e.path == path)?;
    Some(TabFile {
        section,
        path: path.to_owned(),
        row: render_file_row(input, entry, section, true, false),
    })
}

fn render_menu(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let check = |on: bool| if on { "✓" } else { "" };
    format!(
        concat!(
            r#"<div class="mi" data-menu="open-in-editor">{open}<span>Ctrl+Enter</span></div>"#,
            r#"<div class="mi" data-menu="copy">{copy}<span>Ctrl+C</span></div>"#,
            r#"<div class="mi" data-menu="select-all">{all}<span>Ctrl+A</span></div>"#,
            r#"<div class="sep"></div>"#,
            r#"<div class="mi" data-menu="hide-whitespace">{ws}<span>{ws_check}</span></div>"#,
            r#"<div class="mi" data-menu="word-wrap">{wrap}<span>{wrap_check}</span></div>"#,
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

/// One group of the summary list: the working directory or the staged files.
pub struct Group {
    pub section: Section,
    /// The header of the group: title, count and the buttons.
    pub head: String,
    /// The files of the group.
    pub files: Vec<FileRow>,
}

/// One file of a group.
pub struct FileRow {
    pub path: String,
    /// The row with the badge, the path and the buttons.
    pub row: String,
    /// Whether the inline diff of the file is expanded.
    pub open: bool,
}

/// The file a tab shows.
pub struct TabFile {
    pub section: Section,
    pub path: String,
    /// The row with the badge, the path and the buttons.
    pub row: String,
}

/// The parts of the view that change when the repository changes. They are
/// sent to the page as a message, so the frame is never reloaded.
pub struct Regions {
    /// The branch name.
    pub branch: String,
    /// The list of local branches.
    pub branch_menu: String,
    /// The items of the context menu.
    pub ctx: String,
    pub tabs: String,
    /// The commit button.
    pub commit: String,
    /// The cursor position shown next to it.
    pub cursor: String,
    /// The error and info boxes.
    pub status: String,
    /// The box above the groups.
    pub summary: String,
    /// The groups with their files.
    pub groups: Vec<Group>,
    /// The file a tab shows, when a tab is open.
    pub tab: Option<TabFile>,
    /// The log of the git commands that ran.
    pub cmdlog: String,
    /// The author shown above the commit message.
    pub author: String,
}

/// The document of the view.
///
/// It is the same for every state of the repository: the IDE gives a plugin
/// frame the key of its document, so a changed document reloads the frame and
/// the view flashes. The parts that change are sent to the page as messages
/// instead, and the page asks for the state when it is ready.
pub fn shell(strings: &Strings) -> String {
    let mut out = String::with_capacity(16 * 1024);
    out.push_str(HEAD);
    out.push_str(&body(strings));
    out.push_str(SCRIPT);
    out
}

/// The markup of the view. Every changing part is an empty region.
fn body(strings: &Strings) -> String {
    format!(
        concat!(
            r#"<div class="hdr"><div class="branch-box">"#,
            r#"<button class="branch" data-branches title="{branches}">⑂ <span id="branch-label"></span> ▾</button>"#,
            r#"<div id="branch-menu" class="branch-menu" hidden></div></div><span class="spacer"></span>"#,
            r#"<div class="bgroup"><button data-act="pull">↓ {pull}</button></div>"#,
            r#"<div class="bgroup"><button data-act="push">↑ {push}</button></div>"#,
            r#"</div>"#,
            r#"<div id="tabs" class="tabs"></div>"#,
            r#"<div class="composer"><div class="composer-head"><span>{commit_message}</span><span id="composer-author"></span></div>"#,
            r#"<textarea id="msg" spellcheck="false" placeholder="{commit_message}" aria-label="{commit_message}"></textarea>"#,
            r#"<div class="composer-foot"><span class="meta" id="cursor"></span><span id="commit-row"></span></div>"#,
            r#"<div id="msg-status"></div></div>"#,
            r#"<div id="content"></div>"#,
            r#"<div id="ctx" class="ctx" hidden></div>"#,
            r#"<div id="cmdlog" class="cmdlog"></div>"#,
        ),
        branches = esc(strings.branches),
        pull = esc(strings.pull),
        push = esc(strings.push),
        commit_message = esc(strings.commit_message),
    )
}

/// Render the parts of the view the plugin updates.
pub fn render_regions(input: &RenderInput<'_>) -> Regions {
    let s = input.strings;
    let staged = input.entries.iter().filter(|e| e.staged()).count();
    let column = input.message.lines().last().unwrap_or("").chars().count() + 1;
    let noun = if staged == 1 { s.file } else { s.files };
    Regions {
        branch: esc(input.branch),
        branch_menu: render_branch_menu(input),
        ctx: render_menu(input),
        tabs: render_tabs(input),
        commit: format!(
            r#"<button class="primary" data-act="commit"{disabled}>{commit} {count} {noun}</button>"#,
            disabled = if staged == 0 { " disabled" } else { "" },
            commit = esc(s.commit),
            count = staged,
            noun = esc(noun)
        ),
        cursor: format!(
            "{line} 1, {column} {col}",
            line = esc(s.line),
            column = esc(s.column),
            col = column
        ),
        status: render_status(input),
        summary: render_summary(input),
        groups: vec![
            render_group(input, Section::Working),
            render_group(input, Section::Staged),
        ],
        tab: input
            .active_file
            .as_ref()
            .and_then(|(section, path)| render_tab_row(input, *section, path)),
        cmdlog: render_cmdlog(input),
        author: format!(
            r#"<span title="{author}">{name}</span>"#,
            author = esc(s.author),
            name = esc(input.author)
        ),
    }
}

/// The local branches of the repository.
fn render_branch_menu(input: &RenderInput<'_>) -> String {
    let mut out = String::new();
    for branch in input.branches {
        out.push_str(&format!(
            r#"<button class="{class}" data-act="switch-branch" data-value="{value}">{}</button>"#,
            esc(branch),
            class = if branch == input.branch { "cur" } else { "" },
            value = esc(branch)
        ));
    }
    out
}

/// The error and info boxes under the commit message.
fn render_status(input: &RenderInput<'_>) -> String {
    let mut out = String::new();
    if let Some(error) = input.error {
        out.push_str(&format!(r#"<div class="error">{}</div>"#, esc(error)));
    }
    if let Some(info) = input.info {
        out.push_str(&format!(r#"<div class="info">{}</div>"#, esc(info)));
    }
    out
}

/// The log of the git commands that ran.
fn render_cmdlog(input: &RenderInput<'_>) -> String {
    if input.commands.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    out.push_str(&esc(input.strings.git_commands));
    for command in input.commands {
        out.push_str(&format!("<code>{}</code>", esc(command)));
    }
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
            hide_whitespace: false,
            word_wrap: false,
            included_paths: &[],
            commands,
            error: None,
            info: None,
        }
    }

    /// The rows of a group, as one markup.
    fn rows(regions: &Regions, section: Section) -> String {
        regions
            .groups
            .iter()
            .find(|group| group.section == section)
            .map(|group| {
                group
                    .files
                    .iter()
                    .map(|file| file.row.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default()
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
        let branches = vec!["main".to_owned(), "master".to_owned()];
        let commands = vec!["git status --porcelain=v1 -z --untracked-files=all".to_owned()];
        let regions = render_regions(&input(s, &entries, &branches, &commands));
        assert_eq!(regions.branch, "master");
        assert!(regions.branch_menu.contains("data-act=\"switch-branch\""));
        assert!(regions.tabs.contains(">M<"));
        assert!(regions.tabs.contains(">S<"));
        assert!(regions.commit.contains("Commit 1 file"));
        assert!(regions.cmdlog.contains("git status --porcelain=v1"));
        assert!(rows(&regions, Section::Working).contains("data-act=\"expand\""));
        assert!(regions.ctx.contains("data-menu=\"hide-whitespace\""));
        assert!(
            !rows(&regions, Section::Working).contains("diff --git"),
            "no diff --git header in the view"
        );
        let document = shell(s);
        assert!(document.contains("data-branches"));
        assert!(document.contains("id=\"branch-menu\""));
        assert!(document.contains("data-act=\"pull\""));
        assert!(document.contains("data-act=\"push\""));
    }

    #[test]
    fn the_document_holds_no_state_so_the_frame_is_never_reloaded() {
        let s = strings("en");
        let document = shell(s);
        assert_eq!(document, shell(s));
        assert!(!document.contains("a.rs"), "the document names no file");
        assert!(!document.contains("master"), "the document names no branch");
        assert!(
            document.contains("id=\"content\""),
            "the changing parts are regions"
        );
    }

    #[test]
    fn every_region_the_page_updates_exists_in_the_document() {
        let document = shell(strings("en"));
        for id in [
            "branch-label",
            "branch-menu",
            "ctx",
            "tabs",
            "commit-row",
            "cursor",
            "msg-status",
            "content",
            "cmdlog",
            "composer-author",
            "msg",
        ] {
            assert!(
                document.contains(&format!("id=\"{id}\"")),
                "the document has no region {id}"
            );
        }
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
        let file = FileDiff {
            section: Section::Working,
            path: "a.rs",
            file: patch.first(),
        };
        let options = DiffOptions {
            strings: s,
            word_wrap: false,
        };
        let html = render_inline_fragments(&options, &file).concat();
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
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let mut data = input(s, &entries, &branches, &commands);
        data.active_tab = "wd:a.rs";
        data.active_file = Some((Section::Working, "a.rs".into()));
        let regions = render_regions(&data);
        let tab = regions.tab.expect("the tab shows a file");
        assert_eq!(tab.path, "a.rs");
        assert!(
            !tab.row.contains("data-act=\"toggle-all\""),
            "no group triangle"
        );
        assert!(
            !tab.row.contains("data-file-path=\"b.rs\""),
            "only the active file has a row"
        );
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
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let regions = render_regions(&input(s, &entries, &branches, &commands));
        assert!(regions.tabs.contains("badge-d\">D<"));
        let working = regions
            .groups
            .iter()
            .find(|group| group.section == Section::Working)
            .expect("the working group");
        assert!(working.head.contains("data-act=\"toggle-all\""));
        assert!(working.files[0].row.contains("badge-d\">D<"));
    }

    #[test]
    fn chunks_keep_the_markup_and_fit_the_limit() {
        let fragments = vec![
            "<div>a</div>".to_owned(),
            "<div>b</div>".to_owned(),
            "<div>c</div>".to_owned(),
        ];
        let chunks = pack_chunks(fragments.clone(), 20);
        assert!(chunks.len() > 1, "the markup is split");
        for chunk in &chunks {
            assert!(chunk.len() <= 20, "a chunk fits the limit");
        }
        assert_eq!(
            chunks.concat(),
            fragments.concat(),
            "the markup is the same"
        );
    }

    #[test]
    fn one_element_that_is_too_big_stays_whole() {
        let fragments = vec!["x".repeat(50)];
        let chunks = pack_chunks(fragments.clone(), 10);
        assert_eq!(chunks, fragments, "an element is never cut in half");
    }
}
